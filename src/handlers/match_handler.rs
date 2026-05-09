use actix_web::{patch, post, web, HttpResponse};
use chrono::Utc;
use uuid::Uuid;
use log::info;

use crate::AppState;
use crate::errors::AppError;
use crate::models::match_model::{Match, MatchRequest, MatchResponse, UpdateMatchStatusRequest, skills_for_incident_type};
use crate::models::volunteer::Volunteer;
use crate::notification_client::{NotificationPayload, Location, VolunteerInfo, VictimInfo};

const RADIUS_STEPS_KM: &[f64] = &[50.0, 100.0, 200.0];
pub const MAX_REMATCH_RADIUS_KM: f64 = 300.0;

pub(crate) fn haversine_km(lat1: f64, lng1: f64, lat2: f64, lng2: f64) -> f64 {
    let r = 6371.0_f64;
    let dlat = (lat2 - lat1).to_radians();
    let dlng = (lng2 - lng1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlng / 2.0).sin().powi(2);
    r * 2.0 * a.sqrt().asin()
}

/// เลือก volunteer ที่ใกล้ task ที่สุดภายใน radius_km
/// ถ้า task หรือ volunteer ไม่มี GPS จะข้ามคนนั้น
pub(crate) fn pick_volunteer_within<'a>(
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

/// ลอง radius steps (50→100→200km) แล้ว unlimited หรือถ้ามี cap_km จะหยุดที่ cap นั้น
/// cap_km=None → unlimited (initial match); cap_km=Some(r) → hard cap (rematch)
pub(crate) fn pick_volunteer_with_expansion<'a>(
    candidates: &'a [Volunteer],
    task_lat: Option<f64>,
    task_lng: Option<f64>,
    cap_km: Option<f64>,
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
    if task_lat.is_some() && task_lng.is_some() {
        match cap_km {
            Some(cap) => {
                // rematch: hard cap — ไม่เลือกคนที่อยู่เกิน cap km
                pick_volunteer_within(candidates, task_lat, task_lng, cap)
                    .map(|v| (v, format!("matched within {}km cap", cap)))
            }
            None => {
                // initial match: unlimited — เลือกคนที่ใกล้ที่สุดที่มี GPS
                candidates
                    .iter()
                    .find(|v| v.last_lat.is_some() && v.last_lng.is_some())
                    .map(|v| (v, "matched with no radius limit".to_string()))
            }
        }
    } else if cap_km.is_none() {
        // ไม่มี GPS เลย และไม่มี cap — เลือกคนแรก
        candidates.first().map(|v| (v, "matched without GPS (no coordinates available)".to_string()))
    } else {
        None
    }
}

/// skill fallback: คืน skill subsets ที่ลดหลั่นลง
/// เช่น [boat, rescue] → [[boat, rescue], [rescue], [first_aid]]
pub(crate) fn skill_fallbacks(full_skills: &[String]) -> Vec<Vec<String>> {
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
    const KNOWN_TYPES: &[&str] = &["FLOOD", "FIRE", "EARTHQUAKE"];
    if !KNOWN_TYPES.contains(&req.incident_type.to_uppercase().as_str()) {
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

    tokio::time::timeout(std::time::Duration::from_secs(10), async move {
        let volunteers_needed = req.volunteers_needed as i32;
        let required_skills = skills_for_incident_type(&req.incident_type);
        let skill_sets = skill_fallbacks(&required_skills);

        // How many active matches already exist for this request?
        let active_count = state.db.count_active_matches_for_request(&request_id).await?;

        // Already fully matched — return existing (covers both HTTP + SQS paths)
        if active_count >= volunteers_needed as i64 {
            let m = state.db.find_active_match_by_request_id(&request_id).await?
                .ok_or_else(|| AppError::Internal("active match not found".to_string()))?;
            let skills = m.incident_type.as_deref().map(skills_for_incident_type).unwrap_or_default();
            return Ok(HttpResponse::Ok().json(MatchResponse {
                match_id: m.match_id,
                volunteer_id: m.volunteer_id,
                required_skills: skills,
                status: m.status,
                matched_at: m.matched_at,
                volunteers_needed,
                volunteers_matched: active_count as i32,
                note: Some("already fully matched".to_string()),
            }));
        }

        let still_needed = volunteers_needed as i64 - active_count;
        info!(
            "[MATCH] request_id={} incident_type={} need {}/{} more volunteers",
            request_id, req.incident_type, still_needed, volunteers_needed
        );

        // Exclude volunteers already active on this request
        let mut exclude_ids = state.db.find_active_volunteer_ids_for_request(&request_id).await?;

        let mut first_created: Option<Match> = None;
        let mut first_note = String::new();
        let mut newly_matched = 0i32;

        for _ in 0..still_needed {
            let mut picked: Option<(Volunteer, String)> = None;

            'outer: for (skill_idx, skills) in skill_sets.iter().enumerate() {
                let candidates = state.db
                    .list_available_volunteers_excluding(skills, &exclude_ids).await?;
                if candidates.is_empty() { continue; }

                if let Some((v, radius_note)) = pick_volunteer_with_expansion(
                    &candidates, req.task_lat, req.task_lng, None,
                ) {
                    let note = if skill_idx > 0 {
                        let s = format!("skill fallback to {:?}", skills);
                        if radius_note.is_empty() { s } else { format!("{}, {}", s, radius_note) }
                    } else { radius_note };
                    picked = Some((v.clone(), note));
                    break 'outer;
                }
            }

            let (volunteer, expansion_note) = match picked {
                Some(p) => p,
                None => break, // no more available volunteers
            };

            let new_match = Match {
                match_id: format!("MATCH-{}", &Uuid::new_v4().to_string()[..8].to_uppercase()),
                request_id: request_id.clone(),
                volunteer_id: volunteer.volunteer_id.clone(),
                status: "pending".to_string(),
                matched_at: Utc::now(),
                incident_id: req.incident_id.clone(),
                incident_type: Some(req.incident_type.clone()),
                requester_email: req.requester_email.clone(),
                requester_phone: req.requester_phone.clone(),
                volunteers_needed,
                task_lat: req.task_lat,
                task_lng: req.task_lng,
            };

            state.db.create_match(&new_match).await?;
            state.db.update_volunteer_availability(&volunteer.volunteer_id, "busy").await?;
            exclude_ids.push(volunteer.volunteer_id.clone());
            newly_matched += 1;

            if first_created.is_none() {
                first_note = expansion_note;
                first_created = Some(new_match.clone());
            }

            let messenger = state.messenger.clone();
            let mid = new_match.match_id.clone();
            let tid = request_id.clone();
            let vid = volunteer.volunteer_id.clone();
            let iid = req.incident_id.clone();
            tokio::spawn(async move {
                if let Err(e) = messenger
                    .publish_match_status_changed(&mid, &tid, &vid, iid.as_deref(), "pending")
                    .await { log::error!("SNS publish failed: {}", e); }
            });

            {
                let nc = state.notification_client.clone();
                let (lat, lng) = match (req.task_lat, req.task_lng) {
                    (Some(a), Some(b)) => (a, b),
                    _ => volunteer.last_lat.zip(volunteer.last_lng)
                             .unwrap_or((13.7563, 100.5018)),
                };
                let payload = NotificationPayload {
                    match_id: new_match.match_id.clone(),
                    task_id: request_id.clone(),
                    task_title: req.description.clone(),
                    incident_id: req.incident_id.clone(),
                    incident_type: req.incident_type.clone(),
                    status: "pending".to_string(),
                    urgency: None,
                    volunteers_needed: Some(volunteers_needed),
                    location_id: Some(volunteer.area.clone()),
                    location: Location { lat, lng },
                    volunteer: VolunteerInfo {
                        id: volunteer.volunteer_id.clone(),
                        name: volunteer.name.clone(),
                        email: volunteer.email.clone(),
                        phone: volunteer.phone.clone(),
                    },
                    victim: VictimInfo {
                        email: req.requester_email.clone(),
                        phone: req.requester_phone.clone(),
                    },
                };
                tokio::spawn(async move {
                    if let Err(e) = nc.send_notification(&payload).await {
                        log::error!("RightCall notification failed: {}", e);
                    }
                });
            }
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

        let note = {
            let mut parts = Vec::new();
            if !first_note.is_empty() { parts.push(first_note); }
            if total_matched < volunteers_needed {
                parts.push(format!("only {}/{} volunteers available", total_matched, volunteers_needed));
            }
            if parts.is_empty() { None } else { Some(parts.join("; ")) }
        };

        info!(
            "[MATCH] {}/{} volunteers matched for request_id={}",
            total_matched, volunteers_needed, request_id
        );

        if newly_matched > 0 {
            Ok(HttpResponse::Created().json(MatchResponse {
                match_id: ret_match.match_id,
                volunteer_id: ret_match.volunteer_id,
                required_skills,
                status: ret_match.status,
                matched_at: ret_match.matched_at,
                volunteers_needed,
                volunteers_matched: total_matched,
                note,
            }))
        } else {
            Ok(HttpResponse::Ok().json(MatchResponse {
                match_id: ret_match.match_id,
                volunteer_id: ret_match.volunteer_id,
                required_skills,
                status: ret_match.status,
                matched_at: ret_match.matched_at,
                volunteers_needed,
                volunteers_matched: total_matched,
                note,
            }))
        }
    })
    .await
    .unwrap_or_else(|_| Err(AppError::Internal("match timed out — try again".to_string())))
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

    let allowed = matches!(
        (existing.status.as_str(), new_status.as_str()),
        ("pending", "accepted") | ("pending", "declined") |
        ("accepted", "completed") | ("accepted", "declined")
    );
    if !allowed {
        return Err(AppError::BadRequest(format!(
            "cannot transition status from '{}' to '{}'",
            existing.status, new_status
        )));
    }

    state.db.update_match_status(&match_id, &new_status).await?;

    if new_status == "declined" || new_status == "completed" {
        state.db.update_volunteer_availability(&existing.volunteer_id, "available").await?;
    }

    // declined → ไม่ publish ทันที รอ rematch ก่อน
    // ถ้า rematch สำเร็จ จะไม่ต้อง publish declined เลย
    // ถ้า rematch ล้มเหลว rematch block จะ publish declined + exhausted
    if new_status != "declined" {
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
    }

    // Notify when volunteer accepted or completed
    if new_status == "accepted" || new_status == "completed" {
        let notification_client = state.notification_client.clone();
        if let Ok(Some(vol)) = state.db.get_volunteer(&existing.volunteer_id).await {
            let (lat, lng) = match (vol.last_lat, vol.last_lng) {
                (Some(vlat), Some(vlng)) => (vlat, vlng),
                _ => (13.7563, 100.5018),
            };
            let incident_type = existing.incident_type.clone().unwrap_or_default();
            let status_str = new_status.clone();
            let payload = NotificationPayload {
                match_id: match_id.clone(),
                task_id: request_id.clone(),
                task_title: None,
                incident_id: existing.incident_id.clone(),
                incident_type,
                status: status_str,
                urgency: None,
                volunteers_needed: None,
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
                if let Err(e) = notification_client.send_notification(&payload).await {
                    log::error!("RightCall notification failed: {}", e);
                }
            });
        }
    }

    info!("[MATCH] {} status → {}", match_id, new_status);

    // Re-match อัตโนมัติเมื่อ volunteer declined
    if new_status == "declined" {
        let state_clone = state.clone();
        let req_id = request_id.clone();
        let orig_match_id = match_id.clone();
        let orig_vol_id = existing.volunteer_id.clone();
        let itype = existing.incident_type.clone().unwrap_or_default();
        let iid = existing.incident_id.clone();
        let req_email = existing.requester_email.clone();
        let req_phone = existing.requester_phone.clone();
        let vol_needed = existing.volunteers_needed;
        let task_lat = existing.task_lat;
        let task_lng = existing.task_lng;

        tokio::spawn(async move {
            let active_count = match state_clone.db.count_active_matches_for_request(&req_id).await {
                Ok(n) => n,
                Err(e) => { log::error!("[REMATCH] count_active_matches failed: {}", e); return; }
            };

            if active_count >= vol_needed as i64 {
                log::info!(
                    "[REMATCH] request_id={} already fully matched ({}/{}), no rematch needed",
                    req_id, active_count, vol_needed
                );
                return;
            }

            let still_needed = vol_needed as i64 - active_count;

            let declined_ids = match state_clone.db.find_declined_volunteer_ids(&req_id).await {
                Ok(ids) => ids,
                Err(e) => { log::error!("[REMATCH] find_declined_ids failed: {}", e); return; }
            };

            let active_ids = match state_clone.db.find_active_volunteer_ids_for_request(&req_id).await {
                Ok(ids) => ids,
                Err(e) => { log::error!("[REMATCH] find_active_ids failed: {}", e); return; }
            };

            let mut exclude_ids: Vec<String> = declined_ids.into_iter().chain(active_ids).collect();

            let required_skills = skills_for_incident_type(&itype);
            let skill_sets = skill_fallbacks(&required_skills);
            let mut newly_matched = 0i32;

            for _ in 0..still_needed {
                let mut picked: Option<Volunteer> = None;

                for skills in &skill_sets {
                    let candidates = match state_clone.db
                        .list_available_volunteers_excluding(skills, &exclude_ids).await
                    {
                        Ok(c) => c,
                        Err(e) => { log::error!("[REMATCH] list_available_volunteers failed: {}", e); return; }
                    };
                    if candidates.is_empty() { continue; }

                    // ใช้ task coords ที่เก็บไว้ + hard cap เพื่อไม่เลือกคนที่ไกลเกิน MAX_REMATCH_RADIUS_KM
                    if let Some((v, _)) = pick_volunteer_with_expansion(
                        &candidates, task_lat, task_lng, Some(MAX_REMATCH_RADIUS_KM),
                    ) {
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
                    request_id: req_id.clone(),
                    volunteer_id: volunteer.volunteer_id.clone(),
                    status: "pending".to_string(),
                    matched_at: now,
                    incident_id: iid.clone(),
                    incident_type: Some(itype.clone()),
                    requester_email: req_email.clone(),
                    requester_phone: req_phone.clone(),
                    volunteers_needed: vol_needed,
                    task_lat,
                    task_lng,
                };

                if let Err(e) = state_clone.db.create_match(&new_match).await {
                    log::error!("[REMATCH] create_match failed: {}", e);
                    return;
                }
                if let Err(e) = state_clone.db.update_volunteer_availability(&volunteer.volunteer_id, "busy").await {
                    log::error!("[REMATCH] update_availability failed: {}", e);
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
                            .publish_match_status_changed(&mid, &rid, &vid, iid2.as_deref(), "pending")
                            .await
                        {
                            log::error!("SNS publish failed: {}", e);
                        }
                    });
                }

                {
                    let notification_client = state_clone.notification_client.clone();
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
                        if let Err(e) = notification_client.send_notification(&payload).await {
                            log::error!("[REMATCH] RightCall notification failed: {}", e);
                        }
                    });
                }

                log::info!(
                    "[REMATCH] request_id={} → new match {} volunteer={}",
                    req_id, new_match.match_id, volunteer.volunteer_id
                );
            }

            if newly_matched == 0 {
                // rematch ล้มเหลวจริงๆ — ตอนนี้ค่อย publish declined + exhausted
                log::warn!("[REMATCH] request_id={} — no volunteers within {}km, exhausted", req_id, MAX_REMATCH_RADIUS_KM);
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
                        log::error!("SNS publish_declined failed: {}", e);
                    }
                });

                let messenger2 = state_clone.messenger.clone();
                let r = req_id.clone();
                tokio::spawn(async move {
                    if let Err(e) = messenger2
                        .publish_match_exhausted(&r, iid.as_deref(), "no_available_volunteers")
                        .await
                    {
                        log::error!("SNS publish_match_exhausted failed: {}", e);
                    }
                });
            }
        });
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
        status: new_status,
        matched_at: existing.matched_at,
        volunteers_needed: existing.volunteers_needed,
        volunteers_matched: active_count_after as i32,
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
