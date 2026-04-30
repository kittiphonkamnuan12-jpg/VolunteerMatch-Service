use actix_web::{patch, post, web, HttpResponse};
use chrono::Utc;
use uuid::Uuid;
use log::{info, warn};

use crate::AppState;
use crate::errors::AppError;
use crate::models::match_model::{Match, MatchRequest, MatchResponse, UpdateMatchStatusRequest, skills_for_incident_type};
use crate::models::volunteer::Volunteer;
use crate::notification_client::{NotificationPayload, RequesterNotificationPayload, Location};

const RADIUS_STEPS_KM: &[f64] = &[50.0, 100.0, 200.0];

fn haversine_km(lat1: f64, lng1: f64, lat2: f64, lng2: f64) -> f64 {
    let r = 6371.0_f64;
    let dlat = (lat2 - lat1).to_radians();
    let dlng = (lng2 - lng1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlng / 2.0).sin().powi(2);
    r * 2.0 * a.sqrt().asin()
}

/// เลือก volunteer ที่ใกล้ task ที่สุดภายใน radius_km
/// ถ้า task หรือ volunteer ไม่มี GPS จะข้ามคนนั้น
fn pick_volunteer_within<'a>(
    candidates: &'a [Volunteer],
    task_lat: Option<f64>,
    task_lng: Option<f64>,
    radius_km: f64,
) -> Option<&'a Volunteer> {
    let (tlat, tlng) = (task_lat?, task_lng?);
    candidates
        .iter()
        .filter_map(|v| {
            let (vlat, vlng) = (v.last_lat?, v.last_lng?);
            let dist = haversine_km(vlat, vlng, tlat, tlng);
            if dist <= radius_km { Some((v, dist)) } else { None }
        })
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
        .map(|(v, _)| v)
}

/// ลอง radius steps (50→100→200km) แล้ว unlimited
/// คืน (volunteer, note)
fn pick_volunteer_with_expansion<'a>(
    candidates: &'a [Volunteer],
    task_lat: Option<f64>,
    task_lng: Option<f64>,
) -> Option<(&'a Volunteer, String)> {
    for &radius in RADIUS_STEPS_KM {
        if let Some(v) = pick_volunteer_within(candidates, task_lat, task_lng, radius) {
            let note = if radius > RADIUS_STEPS_KM[0] {
                format!("matched with expanded radius {}km", radius)
            } else {
                String::new()
            };
            return Some((v, note));
        }
    }
    // unlimited — เลือกคนแรกที่มี GPS
    if task_lat.is_some() && task_lng.is_some() {
        if let Some(v) = candidates.iter().find(|v| v.last_lat.is_some() && v.last_lng.is_some()) {
            return Some((v, "matched with no radius limit".to_string()));
        }
    }
    // ไม่มี GPS เลย — เลือกคนแรก
    candidates.first().map(|v| (v, "matched without GPS (no coordinates available)".to_string()))
}

/// skill fallback: คืน skill subsets ที่ลดหลั่นลง
/// เช่น [boat, rescue] → [[boat, rescue], [rescue], [first_aid]]
fn skill_fallbacks(full_skills: &[String]) -> Vec<Vec<String>> {
    let mut result = vec![full_skills.to_vec()];
    // ลอง subset ที่ตัดตัวแรกออกทีละตัว
    for i in 1..full_skills.len() {
        result.push(full_skills[i..].to_vec());
    }
    // fallback สุดท้าย: first_aid เสมอ
    let fallback = vec!["first_aid".to_string()];
    if !result.contains(&fallback) {
        result.push(fallback);
    }
    result
}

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

    // Validate
    if req.incident_type.trim().is_empty() {
        return Err(AppError::BadRequest("incident_type is required".to_string()));
    }
    if req.volunteers_needed <= 0 {
        return Err(AppError::UnprocessableEntity(
            "task is not accepting volunteers (volunteers_needed <= 0)".to_string(),
        ));
    }

    // Derive required_skills จาก incident_type
    let required_skills = skills_for_incident_type(&req.incident_type);

    info!(
        "[MATCH] request_id={} incident_id={:?} incident_type={} → required_skills={:?}",
        request_id, req.incident_id, req.incident_type, required_skills
    );

    // ── Radius expansion + Skill fallback ────────────────────────────────────
    // ลำดับ: full skills @ 50km → 100km → 200km → unlimited
    //        → partial skills @ 50km → 100km → 200km → unlimited
    let skill_sets = skill_fallbacks(&required_skills);
    // (volunteer, matched_skills, note)
    let mut found: Option<(Volunteer, Vec<String>, String)> = None;
    let mut idempotency_checked = false;

    'outer: for (skill_idx, skills) in skill_sets.iter().enumerate() {
        let candidates = state.db.list_available_volunteers(skills).await?;
        if candidates.is_empty() {
            continue;
        }

        // Idempotency check — ทำครั้งเดียวเมื่อมี candidate ชุดแรก
        if !idempotency_checked {
            idempotency_checked = true;
            for v in &candidates {
                if let Some(m) = state
                    .db
                    .find_match_by_task_volunteer(&request_id, &v.volunteer_id)
                    .await?
                {
                    info!("[MATCH] duplicate request, returning existing: {}", m.match_id);
                    return Ok(HttpResponse::Ok().json(MatchResponse {
                        match_id: m.match_id,
                        volunteer_id: m.volunteer_id,
                        required_skills: required_skills.clone(),
                        status: m.status,
                        matched_at: m.matched_at,
                        note: Some("match already exists".to_string()),
                    }));
                }
            }
        }

        if let Some((v, radius_note)) = pick_volunteer_with_expansion(&candidates, req.task_lat, req.task_lng) {
            let note = if skill_idx > 0 {
                let skill_note = format!("skill fallback to {:?}", skills);
                if radius_note.is_empty() { skill_note } else { format!("{}, {}", skill_note, radius_note) }
            } else {
                radius_note
            };
            found = Some((v.clone(), skills.clone(), note));
            break 'outer;
        }
    }

    let (volunteer, matched_skills, match_note) = found.ok_or_else(|| AppError::UnprocessableEntity(
        "no available volunteers found (tried radius expansion up to 200km+ and skill fallback)".to_string(),
    ))?;

    // Create match record
    let now = Utc::now();
    let new_match = Match {
        match_id: format!("MATCH-{}", &Uuid::new_v4().to_string()[..8].to_uppercase()),
        request_id: request_id.clone(),
        volunteer_id: volunteer.volunteer_id.clone(),
        status: "pending".to_string(),
        matched_at: now,
        incident_id: req.incident_id.clone(),
        incident_type: Some(req.incident_type.clone()),
        requester_email: req.requester_email.clone(),
        requester_phone: req.requester_phone.clone(),
    };

    state.db.create_match(&new_match).await?;
    state.db.update_volunteer_availability(&volunteer.volunteer_id, "busy").await?;

    // Publish SNS event (async)
    let messenger = state.messenger.clone();
    let mid = new_match.match_id.clone();
    let tid = request_id.clone();
    let vid = volunteer.volunteer_id.clone();
    let iid = req.incident_id.clone();
    tokio::spawn(async move {
        if let Err(e) = messenger.publish_match_status_changed(&mid, &tid, &vid, iid.as_deref(), "pending").await {
            log::error!("SNS publish failed: {}", e);
        }
    });

    // Send RightCall notification (async)
    if let Some(ref email) = volunteer.email {
        let notification_client = state.notification_client.clone();
        let (lat, lng) = match (req.task_lat, req.task_lng) {
            (Some(tlat), Some(tlng)) => (tlat, tlng),
            _ => match (volunteer.last_lat, volunteer.last_lng) {
                (Some(vlat), Some(vlng)) => (vlat, vlng),
                _ => (13.7563, 100.5018),
            }
        };
        let payload = NotificationPayload {
            request_id: request_id.clone(),
            match_id: new_match.match_id.clone(),
            volunteer_id: volunteer.volunteer_id.clone(),
            name: volunteer.name.clone(),
            email: email.clone(),
            location: Location { lat, lng },
            incident_type: req.incident_type.clone(),
            incident_id: req.incident_id.clone(),
            required_skills: matched_skills.clone(),
            description: req.description.clone(),
        };
        tokio::spawn(async move {
            if let Err(e) = notification_client.send_volunteer_match_notification(&payload).await {
                log::error!("RightCall notification failed: {}", e);
            }
        });
    } else {
        warn!("[MATCH] volunteer {} has no email, skipping volunteer notification", volunteer.volunteer_id);
    }

    // Send RightCall notification to requester (async)
    if let Some(ref requester_email) = req.requester_email {
        let notification_client = state.notification_client.clone();
        let (lat, lng) = match (req.task_lat, req.task_lng) {
            (Some(tlat), Some(tlng)) => (tlat, tlng),
            _ => match (volunteer.last_lat, volunteer.last_lng) {
                (Some(vlat), Some(vlng)) => (vlat, vlng),
                _ => (13.7563, 100.5018),
            }
        };
        let payload = RequesterNotificationPayload {
            request_id: request_id.clone(),
            match_id: new_match.match_id.clone(),
            incident_id: req.incident_id.clone(),
            email: requester_email.clone(),
            phone: req.requester_phone.clone(),
            volunteer_name: volunteer.name.clone(),
            volunteer_id: volunteer.volunteer_id.clone(),
            status: "pending".to_string(),
            location: Location { lat, lng },
        };
        tokio::spawn(async move {
            if let Err(e) = notification_client.send_requester_notification(&payload).await {
                log::error!("RightCall requester notification failed: {}", e);
            }
        });
    } else {
        warn!("[MATCH] no requester_email, skipping requester notification");
    }

    info!(
        "[MATCH] created: {} volunteer={} task={} skills={:?} note={}",
        new_match.match_id, volunteer.volunteer_id, request_id, matched_skills, match_note
    );

    Ok(HttpResponse::Created().json(MatchResponse {
        match_id: new_match.match_id,
        volunteer_id: volunteer.volunteer_id.clone(),
        required_skills: matched_skills,
        status: "pending".to_string(),
        matched_at: now,
        note: if match_note.is_empty() { None } else { Some(match_note) },
    }))
}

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

    if existing.request_id != request_id {
        return Err(AppError::NotFound(format!("match {} not found for request {}", match_id, request_id)));
    }

    match existing.status.as_str() {
        "completed" | "declined" => {
            return Err(AppError::BadRequest(format!(
                "cannot change status from {} to {}",
                existing.status, new_status
            )));
        }
        _ => {}
    }

    state.db.update_match_status(&match_id, &new_status).await?;

    if new_status == "declined" || new_status == "completed" {
        state.db.update_volunteer_availability(&existing.volunteer_id, "available").await?;
    }

    let messenger = state.messenger.clone();
    let mid = match_id.clone();
    let tid = request_id.clone();
    let vid = existing.volunteer_id.clone();
    let iid = existing.incident_id.clone();
    let sc = new_status.clone();
    tokio::spawn(async move {
        if let Err(e) = messenger.publish_match_status_changed(&mid, &tid, &vid, iid.as_deref(), &sc).await {
            log::error!("SNS publish failed: {}", e);
        }
    });

    // Notify requester when volunteer accepted or completed
    if new_status == "accepted" || new_status == "completed" {
        if let Some(ref requester_email) = existing.requester_email {
            let notification_client = state.notification_client.clone();
            // Look up volunteer for name
            if let Ok(Some(vol)) = state.db.get_volunteer(&existing.volunteer_id).await {
                let (lat, lng) = match (vol.last_lat, vol.last_lng) {
                    (Some(vlat), Some(vlng)) => (vlat, vlng),
                    _ => (13.7563, 100.5018),
                };
                let payload = RequesterNotificationPayload {
                    request_id: request_id.clone(),
                    match_id: match_id.clone(),
                    incident_id: existing.incident_id.clone(),
                    email: requester_email.clone(),
                    phone: existing.requester_phone.clone(),
                    volunteer_name: vol.name.clone(),
                    volunteer_id: vol.volunteer_id.clone(),
                    status: new_status.clone(),
                    location: Location { lat, lng },
                };
                tokio::spawn(async move {
                    if let Err(e) = notification_client.send_requester_notification(&payload).await {
                        log::error!("RightCall requester notification failed: {}", e);
                    }
                });
            }
        }
    }

    info!("[MATCH] {} status → {}", match_id, new_status);

    // Re-match อัตโนมัติเมื่อ volunteer declined
    if new_status == "declined" {
        let state_clone = state.clone();
        let req_id = request_id.clone();
        let itype = existing.incident_type.clone().unwrap_or_default();
        let iid = existing.incident_id.clone();
        let req_email = existing.requester_email.clone();
        let req_phone = existing.requester_phone.clone();

        tokio::spawn(async move {
            let declined_ids = match state_clone.db.find_declined_volunteer_ids(&req_id).await {
                Ok(ids) => ids,
                Err(e) => {
                    log::error!("[REMATCH] cannot get declined ids: {}", e);
                    return;
                }
            };

            let required_skills = skills_for_incident_type(&itype);

            let candidates = match state_clone.db
                .list_available_volunteers_excluding(&required_skills, &declined_ids)
                .await
            {
                Ok(c) => c,
                Err(e) => {
                    log::error!("[REMATCH] cannot list volunteers: {}", e);
                    return;
                }
            };

            if candidates.is_empty() {
                log::warn!("[REMATCH] request_id={} — no more volunteers, exhausted", req_id);
                let messenger = state_clone.messenger.clone();
                let r = req_id.clone();
                tokio::spawn(async move {
                    if let Err(e) = messenger.publish_match_exhausted(&r, iid.as_deref(), "no_available_volunteers").await {
                        log::error!("SNS publish_match_exhausted failed: {}", e);
                    }
                });
                return;
            }

            // หา volunteer ที่ใกล้สุด (ใช้ GPS จาก match เดิมไม่ได้ ต้องส่งมาใหม่)
            // ใช้ pick_volunteer แต่ไม่รู้ task GPS ตอน re-match
            // เลือกคนแรกที่มี GPS (best effort)
            let volunteer = candidates.iter()
                .find(|v| v.last_lat.is_some() && v.last_lng.is_some())
                .or_else(|| candidates.first());

            let volunteer = match volunteer {
                Some(v) => v,
                None => return,
            };

            let now = Utc::now();
            let new_match = Match {
                match_id: format!("MATCH-{}", &Uuid::new_v4().to_string()[..8].to_uppercase()),
                request_id: req_id.clone(),
                volunteer_id: volunteer.volunteer_id.clone(),
                status: "pending".to_string(),
                matched_at: now,
                incident_id: iid.clone(),
                incident_type: Some(itype.clone()),
                requester_email: req_email.clone(),
                requester_phone: req_phone.clone(),
            };

            if let Err(e) = state_clone.db.create_match(&new_match).await {
                log::error!("[REMATCH] create_match failed: {}", e);
                return;
            }
            if let Err(e) = state_clone.db.update_volunteer_availability(&volunteer.volunteer_id, "busy").await {
                log::error!("[REMATCH] update_availability failed: {}", e);
            }

            // SNS
            let messenger = state_clone.messenger.clone();
            let mid = new_match.match_id.clone();
            let rid = req_id.clone();
            let vid = volunteer.volunteer_id.clone();
            let iid2 = iid.clone();
            tokio::spawn(async move {
                if let Err(e) = messenger.publish_match_status_changed(&mid, &rid, &vid, iid2.as_deref(), "pending").await {
                    log::error!("SNS publish failed: {}", e);
                }
            });

            // RightCall notification ไปหา volunteer ใหม่
            if let Some(ref email) = volunteer.email {
                let notification_client = state_clone.notification_client.clone();
                let (lat, lng) = match (volunteer.last_lat, volunteer.last_lng) {
                    (Some(vlat), Some(vlng)) => (vlat, vlng),
                    _ => (13.7563, 100.5018),
                };
                let payload = NotificationPayload {
                    request_id: req_id.clone(),
                    match_id: new_match.match_id.clone(),
                    volunteer_id: volunteer.volunteer_id.clone(),
                    name: volunteer.name.clone(),
                    email: email.clone(),
                    location: Location { lat, lng },
                    incident_type: itype.clone(),
                    incident_id: iid.clone(),
                    required_skills,
                    description: None,
                };
                tokio::spawn(async move {
                    if let Err(e) = notification_client.send_volunteer_match_notification(&payload).await {
                        log::error!("[REMATCH] RightCall notification failed: {}", e);
                    }
                });
            }

            log::info!(
                "[REMATCH] request_id={} → new match {} volunteer={}",
                req_id, new_match.match_id, volunteer.volunteer_id
            );
        });
    }

    let required_skills = existing.incident_type
        .as_deref()
        .map(skills_for_incident_type)
        .unwrap_or_else(|| vec!["first_aid".to_string()]);

    Ok(HttpResponse::Ok().json(MatchResponse {
        match_id,
        volunteer_id: existing.volunteer_id,
        required_skills,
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
        // volunteer มี ["boat", "rescue"] ตรงกับ FLOOD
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
        // volunteer มีแค่ "driving" แต่ FLOOD ต้องการ "boat", "rescue"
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

    // radius expansion: volunteer ที่ ~700km ยังควร match ได้ผ่าน unlimited fallback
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
                "task_lat": 18.7883,  // Chiang Mai ~700km
                "task_lng": 98.9853,
                "volunteers_needed": 2
            }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        // ระบบ expand radius → unlimited → match ได้
        assert_eq!(resp.status(), StatusCode::CREATED);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["volunteer_id"], "VOL-TEST0001");
        // note ควรบอกว่า expand radius
        assert!(body["note"].as_str().unwrap_or("").contains("no radius limit"));
    }

    // ถ้าไม่มี volunteer เลย ยังคืน 422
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
        vol_near.last_lng = Some(100.5018); // Bangkok ~0km

        let mut vol_far = test_volunteer("VOL-FAR00002");
        vol_far.skills = vec!["boat".to_string(), "rescue".to_string()];
        vol_far.last_lat = Some(13.8199);
        vol_far.last_lng = Some(100.0632); // Nakhon Pathom ~45km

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
        // VOL-1 declined แล้ว → ระบบควร match VOL-2 อัตโนมัติ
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
        // re-match เกิดใน background tokio::spawn ดังนั้น test แค่ verify response ถูกต้อง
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
        };
        let db = MockDb::new().with_volunteer(vol).with_match(existing);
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
        assert_eq!(resp.status(), StatusCode::OK);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["match_id"], "MATCH-ABCD1234");
        assert_eq!(body["note"], "match already exists");
    }
}
