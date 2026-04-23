use actix_web::{patch, post, web, HttpResponse};
use chrono::Utc;
use uuid::Uuid;
use log::{info, warn};
use std::time::Duration;

/// Haversine distance in km between two GPS coordinates
fn haversine_km(lat1: f64, lng1: f64, lat2: f64, lng2: f64) -> f64 {
    let r = 6371.0_f64;
    let dlat = (lat2 - lat1).to_radians();
    let dlng = (lng2 - lng1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlng / 2.0).sin().powi(2);
    r * 2.0 * a.sqrt().asin()
}

use crate::AppState;
use crate::errors::AppError;
use crate::models::match_model::{Match, MatchResponse, MatchVolunteerRequest, UpdateMatchStatusRequest};

/// Call Incident Service to verify the incident is ACTIVE.
/// Retries up to 3 times with exponential backoff (1s, 2s, 4s).
/// Returns Err(AppError::UnprocessableEntity) if unavailable after all retries.
async fn validate_incident_active(incident_id: &str) -> Result<(), AppError> {
    #[cfg(test)]
    if std::env::var("SKIP_INCIDENT_VALIDATION").is_ok() {
        return Ok(());
    }
    let base_url = match std::env::var("INCIDENT_SERVICE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
    {
        Some(url) => url,
        None => {
            warn!("[INCIDENT] INCIDENT_SERVICE_URL not configured, skipping active-check for {}", incident_id);
            return Ok(());
        }
    };
    let url = format!("{}/incidents/{}", base_url, incident_id);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let mut delay_secs = 1u64;
    for attempt in 1..=3 {
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                // Parse body and verify incident status is ACTIVE or VERIFIED
                let body: serde_json::Value = resp
                    .json()
                    .await
                    .unwrap_or(serde_json::Value::Null);
                let status = body
                    .get("status")
                    .and_then(|s| s.as_str())
                    .unwrap_or("");
                if status == "ACTIVE" || status == "VERIFIED" {
                    return Ok(());
                }
                warn!(
                    "[INCIDENT] attempt {}: incident status is '{}', not ACTIVE/VERIFIED",
                    attempt, status
                );
                return Err(AppError::UnprocessableEntity(format!(
                    "incident is not active (status={})",
                    status
                )));
            }
            Ok(resp) => {
                warn!(
                    "[INCIDENT] attempt {}: received non-2xx status {}",
                    attempt,
                    resp.status()
                );
            }
            Err(e) => {
                warn!("[INCIDENT] attempt {}: request error: {}", attempt, e);
            }
        }
        if attempt < 3 {
            tokio::time::sleep(Duration::from_secs(delay_secs)).await;
            delay_secs *= 2;
        }
    }

    Err(AppError::UnprocessableEntity(
        "incident service unavailable".to_string(),
    ))
}

#[utoipa::path(
    post,
    path = "/v1/tasks/{task_id}/match",
    params(
        ("task_id" = String, Path, description = "Task ID")
    ),
    request_body = MatchVolunteerRequest,
    responses(
        (status = 201, description = "Match created", body = MatchResponse),
        (status = 200, description = "Match already exists (idempotent)", body = MatchResponse),
        (status = 404, description = "Task not found"),
        (status = 422, description = "Volunteer not available or skills do not match")
    ),
    tag = "Matches"
)]
#[post("/tasks/{task_id}/match")]
pub async fn match_volunteer(
    state: web::Data<AppState>,
    path: web::Path<String>,
    body: web::Json<MatchVolunteerRequest>,
) -> Result<HttpResponse, AppError> {
    let task_id = path.into_inner();
    let req = body.into_inner();

    if req.volunteer_id.trim().is_empty() {
        return Err(AppError::BadRequest("volunteer_id is required".to_string()));
    }

    // Load task
    let task = state
        .db
        .get_task(&task_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("task {} not found", task_id)))?;

    // Validate incident is ACTIVE/VERIFIED via Incident Service
    validate_incident_active(&task.incident_id).await?;

    // Task must be open or partially_filled
    if task.status != "open" && task.status != "partially_filled" {
        return Err(AppError::UnprocessableEntity(
            "task is not accepting volunteers".to_string(),
        ));
    }

    // Idempotency check — before availability check
    if let Some(existing) = state
        .db
        .find_match_by_task_volunteer(&task_id, &req.volunteer_id)
        .await?
    {
        info!(
            "[MATCH] duplicate match request, returning existing: {}",
            existing.match_id
        );
        return Ok(HttpResponse::Ok().json(MatchResponse {
            match_id: existing.match_id,
            status: existing.status,
            matched_at: existing.matched_at,
            note: Some("match already exists".to_string()),
        }));
    }

    // Load volunteer
    let volunteer = state
        .db
        .get_volunteer(&req.volunteer_id)
        .await?
        .ok_or_else(|| AppError::UnprocessableEntity("volunteer not found".to_string()))?;

    // Check availability
    if volunteer.availability != "available" {
        return Err(AppError::UnprocessableEntity(
            "volunteer is not available or skills do not match".to_string(),
        ));
    }

    // Check skills match
    let has_skill = task
        .required_skills
        .iter()
        .all(|s| volunteer.skills.contains(s));
    if !has_skill {
        return Err(AppError::UnprocessableEntity(
            "volunteer is not available or skills do not match".to_string(),
        ));
    }

    // Check proximity: GPS-based (Haversine) if both have coordinates, else string area fallback
    const MAX_RADIUS_KM: f64 = 50.0;
    match (volunteer.last_lat, volunteer.last_lng, task.task_lat, task.task_lng) {
        (Some(vlat), Some(vlng), Some(tlat), Some(tlng)) => {
            let dist = haversine_km(vlat, vlng, tlat, tlng);
            if dist > MAX_RADIUS_KM {
                return Err(AppError::UnprocessableEntity(format!(
                    "volunteer is {:.1}km away from task location (max {}km)",
                    dist, MAX_RADIUS_KM as i32
                )));
            }
            info!("[MATCH] GPS proximity OK: {:.1}km", dist);
        }
        _ => {
            // Fallback: string area match
            if volunteer.area != task.location_id {
                return Err(AppError::UnprocessableEntity(
                    "volunteer area does not match task location".to_string(),
                ));
            }
        }
    }

    // Increment volunteers_matched with optimistic locking
    state
        .db
        .increment_volunteers_matched(&task_id, task.volunteers_needed)
        .await?;

    // Create match record
    let now = Utc::now();
    let new_match = Match {
        match_id: format!("MATCH-{}", &Uuid::new_v4().to_string()[..8].to_uppercase()),
        task_id: task_id.clone(),
        volunteer_id: req.volunteer_id.clone(),
        status: "pending".to_string(),
        matched_at: now,
    };

    state.db.create_match(&new_match).await?;

    // Mark volunteer as busy
    state
        .db
        .update_volunteer_availability(&req.volunteer_id, "busy")
        .await?;

    // Publish async match.status_changed event
    let messenger = state.messenger.clone();
    let mid = new_match.match_id.clone();
    let tid = task_id.clone();
    let vid = req.volunteer_id.clone();
    tokio::spawn(async move {
        if let Err(e) = messenger
            .publish_match_status_changed(&mid, &tid, &vid, "pending")
            .await
        {
            log::error!("async publish match.status_changed failed: {}", e);
        }
    });

    info!(
        "[MATCH] created: {} (volunteer={} task={})",
        new_match.match_id, req.volunteer_id, task_id
    );

    Ok(HttpResponse::Created().json(MatchResponse {
        match_id: new_match.match_id,
        status: new_match.status,
        matched_at: now,
        note: None,
    }))
}

#[utoipa::path(
    patch,
    path = "/v1/tasks/{task_id}/matches/{match_id}/status",
    params(
        ("task_id" = String, Path, description = "Task ID"),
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
#[patch("/tasks/{task_id}/matches/{match_id}/status")]
pub async fn update_match_status(
    state: web::Data<AppState>,
    path: web::Path<(String, String)>,
    body: web::Json<UpdateMatchStatusRequest>,
) -> Result<HttpResponse, AppError> {
    let (task_id, match_id) = path.into_inner();
    let new_status = body.into_inner().status;

    let valid = ["accepted", "declined", "completed"];
    if !valid.contains(&new_status.as_str()) {
        return Err(AppError::BadRequest(
            "status must be one of: accepted, declined, completed".to_string(),
        ));
    }

    let existing = state
        .db
        .find_match_by_id(&match_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("match {} not found", match_id)))?;

    if existing.task_id != task_id {
        return Err(AppError::NotFound(format!("match {} not found for task {}", match_id, task_id)));
    }

    // ห้าม transition ที่ไม่สมเหตุสมผล
    match (existing.status.as_str(), new_status.as_str()) {
        ("completed" | "declined", _) => {
            return Err(AppError::BadRequest(format!(
                "cannot change status from {} to {}",
                existing.status, new_status
            )));
        }
        _ => {}
    }

    state.db.update_match_status(&match_id, &new_status).await?;

    // คืน volunteer เป็น available เมื่อ declined หรือ completed
    if new_status == "declined" || new_status == "completed" {
        state
            .db
            .update_volunteer_availability(&existing.volunteer_id, "available")
            .await?;

        if new_status == "declined" {
            state.db.decrement_volunteers_matched(&task_id).await?;
        }
    }

    // Publish async event
    let messenger = state.messenger.clone();
    let mid = match_id.clone();
    let tid = task_id.clone();
    let vid = existing.volunteer_id.clone();
    let status_clone = new_status.clone();
    tokio::spawn(async move {
        if let Err(e) = messenger
            .publish_match_status_changed(&mid, &tid, &vid, &status_clone)
            .await
        {
            log::error!("async publish match.status_changed failed: {}", e);
        }
    });

    info!("[MATCH] {} status updated to {}", match_id, new_status);

    Ok(HttpResponse::Ok().json(MatchResponse {
        match_id,
        status: new_status,
        matched_at: existing.matched_at,
        note: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{http::StatusCode, test, App};
    use chrono::Utc;
    use crate::models::match_model::Match;
    use crate::test_helpers::{make_state, test_task, test_volunteer, MockDb};

    fn set_skip_incident_validation() {
        std::env::set_var("SKIP_INCIDENT_VALIDATION", "1");
    }

    #[actix_web::test]
    async fn match_empty_volunteer_id_returns_400() {
        let db = MockDb::new().with_task(test_task("TASK-00000001"));
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/tasks/TASK-00000001/match")
            .set_json(&serde_json::json!({"volunteer_id": "   "}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn match_task_not_found_returns_404() {
        set_skip_incident_validation();
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(match_volunteer),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/tasks/TASK-NOTEXIST/match")
            .set_json(&serde_json::json!({"volunteer_id": "VOL-TEST0001"}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[actix_web::test]
    async fn match_volunteer_not_found_returns_422() {
        set_skip_incident_validation();
        let db = MockDb::new().with_task(test_task("TASK-00000001"));
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/tasks/TASK-00000001/match")
            .set_json(&serde_json::json!({"volunteer_id": "VOL-NOTEXIST"}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[actix_web::test]
    async fn match_volunteer_not_available_returns_422() {
        set_skip_incident_validation();
        let mut vol = test_volunteer("VOL-TEST0001");
        vol.availability = "busy".to_string();
        let db = MockDb::new()
            .with_task(test_task("TASK-00000001"))
            .with_volunteer(vol);
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/tasks/TASK-00000001/match")
            .set_json(&serde_json::json!({"volunteer_id": "VOL-TEST0001"}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[actix_web::test]
    async fn match_skills_mismatch_returns_422() {
        set_skip_incident_validation();
        let mut task = test_task("TASK-00000001");
        task.required_skills = vec!["boat".to_string()]; // vol มีแค่ "driving"
        let db = MockDb::new()
            .with_task(task)
            .with_volunteer(test_volunteer("VOL-TEST0001"));
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/tasks/TASK-00000001/match")
            .set_json(&serde_json::json!({"volunteer_id": "VOL-TEST0001"}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[actix_web::test]
    async fn match_area_mismatch_returns_422() {
        set_skip_incident_validation();
        let mut task = test_task("TASK-00000001");
        // Chiang Mai GPS (~700km from Bangkok volunteer)
        task.task_lat = Some(18.7883);
        task.task_lng = Some(98.9853);
        task.location_id = "CNX".to_string();
        let db = MockDb::new()
            .with_task(task)
            .with_volunteer(test_volunteer("VOL-TEST0001"));
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/tasks/TASK-00000001/match")
            .set_json(&serde_json::json!({"volunteer_id": "VOL-TEST0001"}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[actix_web::test]
    async fn match_valid_returns_201_with_match_id() {
        set_skip_incident_validation();
        let db = MockDb::new()
            .with_task(test_task("TASK-00000001"))
            .with_volunteer(test_volunteer("VOL-TEST0001"));
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/tasks/TASK-00000001/match")
            .set_json(&serde_json::json!({"volunteer_id": "VOL-TEST0001"}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::CREATED);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert!(body["match_id"].as_str().unwrap().starts_with("MATCH-"));
        assert_eq!(body["status"], "pending");
    }

    #[actix_web::test]
    async fn match_idempotent_second_call_returns_200_with_note() {
        set_skip_incident_validation();
        let existing_match = Match {
            match_id: "MATCH-ABCD1234".to_string(),
            task_id: "TASK-00000001".to_string(),
            volunteer_id: "VOL-TEST0001".to_string(),
            status: "pending".to_string(),
            matched_at: Utc::now(),
        };
        let db = MockDb::new()
            .with_task(test_task("TASK-00000001"))
            .with_volunteer(test_volunteer("VOL-TEST0001"))
            .with_match(existing_match);
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(match_volunteer),
        )
        .await;

        let req = test::TestRequest::post()
            .uri("/tasks/TASK-00000001/match")
            .set_json(&serde_json::json!({"volunteer_id": "VOL-TEST0001"}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["match_id"], "MATCH-ABCD1234");
        assert_eq!(body["note"], "match already exists");
    }
}
