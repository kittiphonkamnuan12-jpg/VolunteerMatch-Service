use actix_web::{delete, get, patch, post, web, HttpResponse};
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;
use tracing::info;

use crate::AppState;
use crate::errors::AppError;
use crate::matching::{Availability, THAILAND_LAT_RANGE, THAILAND_LNG_RANGE};

#[derive(Deserialize)]
pub struct PaginationParams {
    #[serde(default = "default_limit")]
    limit: i64,
    #[serde(default)]
    offset: i64,
}

fn default_limit() -> i64 { 50 }
use crate::models::volunteer::{
    RegisterVolunteerRequest, RegisterVolunteerResponse,
    UpdateLocationRequest, LocationResponse, Volunteer, VolunteerProfile,
};

#[utoipa::path(
    post,
    path = "/v1/volunteers",
    request_body = RegisterVolunteerRequest,
    responses(
        (status = 201, description = "Volunteer registered", body = RegisterVolunteerResponse),
        (status = 400, description = "Missing required fields")
    ),
    tag = "Volunteers"
)]
#[post("/volunteers")]
pub async fn register_volunteer(
    state: web::Data<AppState>,
    body: web::Json<RegisterVolunteerRequest>,
) -> Result<HttpResponse, AppError> {
    let req = body.into_inner();

    if req.name.trim().is_empty()
        || req.phone.trim().is_empty()
        || req.skills.is_empty()
        || req.area.trim().is_empty()
    {
        return Err(AppError::BadRequest(
            "missing required fields: name, phone, skills, area".to_string(),
        ));
    }

    let now = Utc::now();
    let volunteer = Volunteer {
        volunteer_id: format!("VOL-{}", &Uuid::new_v4().to_string()[..8].to_uppercase()),
        name: req.name,
        phone: req.phone,
        email: req.email,
        skills: req.skills,
        area: req.area,
        availability: Availability::Available.as_str().to_string(),
        last_lat: None,
        last_lng: None,
        location_updated_at: None,
        created_at: now,
    };

    state.db.create_volunteer(&volunteer).await?;

    info!("[VOLUNTEER] registered: {}", volunteer.volunteer_id);

    Ok(HttpResponse::Created().json(RegisterVolunteerResponse {
        volunteer_id: volunteer.volunteer_id,
        availability: volunteer.availability,
        created_at: now,
    }))
}

#[utoipa::path(
    patch,
    path = "/v1/volunteers/{volunteer_id}/location",
    params(
        ("volunteer_id" = String, Path, description = "Volunteer ID")
    ),
    request_body = UpdateLocationRequest,
    responses(
        (status = 200, description = "Location updated", body = LocationResponse),
        (status = 400, description = "Invalid coordinates"),
        (status = 404, description = "Volunteer not found")
    ),
    tag = "Volunteers"
)]
#[patch("/volunteers/{volunteer_id}/location")]
pub async fn update_location(
    state: web::Data<AppState>,
    path: web::Path<String>,
    body: web::Json<UpdateLocationRequest>,
) -> Result<HttpResponse, AppError> {
    let volunteer_id = path.into_inner();
    let req = body.into_inner();

    if !THAILAND_LAT_RANGE.contains(&req.lat) || !THAILAND_LNG_RANGE.contains(&req.lng) {
        return Err(AppError::BadRequest(
            "invalid coordinates: lat/lng out of Thailand bounds".to_string(),
        ));
    }

    let now = Utc::now();

    state
        .db
        .update_volunteer_location(&volunteer_id, req.lat, req.lng, now)
        .await?;

    let messenger = state.messenger.clone();
    let vid = volunteer_id.clone();
    tokio::spawn(async move {
        if let Err(e) = messenger
            .publish_location_updated(&vid, req.lat, req.lng)
            .await
        {
            tracing::error!("async publish failed: {}", e);
        }
    });

    info!(
        "[VOLUNTEER] location updated: {} lat={} lng={}",
        volunteer_id, req.lat, req.lng
    );

    Ok(HttpResponse::Ok().json(LocationResponse {
        volunteer_id,
        lat: req.lat,
        lng: req.lng,
        location_updated_at: now,
    }))
}

#[utoipa::path(
    get,
    path = "/v1/volunteers/{volunteer_id}/location",
    params(
        ("volunteer_id" = String, Path, description = "Volunteer ID")
    ),
    responses(
        (status = 200, description = "Current GPS location", body = LocationResponse),
        (status = 404, description = "Volunteer not found or no GPS data")
    ),
    tag = "Volunteers"
)]
#[get("/volunteers/{volunteer_id}/location")]
pub async fn get_location(
    state: web::Data<AppState>,
    path: web::Path<String>,
) -> Result<HttpResponse, AppError> {
    let volunteer_id = path.into_inner();

    let volunteer = state
        .db
        .get_volunteer(&volunteer_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("volunteer {} not found", volunteer_id)))?;

    let (lat, lng) = match (volunteer.last_lat, volunteer.last_lng) {
        (Some(lat), Some(lng)) => (lat, lng),
        _ => return Err(AppError::NotFound("no GPS data yet".to_string())),
    };

    Ok(HttpResponse::Ok().json(LocationResponse {
        volunteer_id: volunteer.volunteer_id,
        lat,
        lng,
        location_updated_at: volunteer.location_updated_at.unwrap_or_else(Utc::now),
    }))
}

#[utoipa::path(
    get,
    path = "/v1/volunteers/{volunteer_id}",
    params(
        ("volunteer_id" = String, Path, description = "Volunteer ID")
    ),
    responses(
        (status = 200, description = "Volunteer profile", body = VolunteerProfile),
        (status = 404, description = "Volunteer not found")
    ),
    tag = "Volunteers"
)]
#[get("/volunteers/{volunteer_id}")]
pub async fn get_volunteer_profile(
    state: web::Data<AppState>,
    path: web::Path<String>,
) -> Result<HttpResponse, AppError> {
    let volunteer_id = path.into_inner();

    let v = state
        .db
        .get_volunteer(&volunteer_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("volunteer {} not found", volunteer_id)))?;

    Ok(HttpResponse::Ok().json(VolunteerProfile {
        volunteer_id: v.volunteer_id,
        name: v.name,
        phone: v.phone,
        email: v.email,
        skills: v.skills,
        area: v.area,
        availability: v.availability,
        created_at: v.created_at,
    }))
}

/// GET /volunteers?limit=50&offset=0
#[get("/volunteers")]
pub async fn list_volunteers(
    state: web::Data<AppState>,
    query: web::Query<PaginationParams>,
) -> Result<HttpResponse, AppError> {
    let limit = query.limit.clamp(1, 200);
    let offset = query.offset.max(0);
    let (items, total) = state.db.list_volunteers_paged(limit, offset).await?;
    Ok(HttpResponse::Ok().json(serde_json::json!({
        "items": items,
        "total": total,
        "limit": limit,
        "offset": offset,
    })))
}

/// PATCH /volunteers/{volunteer_id}/availability — เปลี่ยน status (available/busy/completed)
#[patch("/volunteers/{volunteer_id}/availability")]
pub async fn update_availability(
    state: web::Data<AppState>,
    path: web::Path<String>,
    body: web::Json<serde_json::Value>,
) -> Result<HttpResponse, AppError> {
    let volunteer_id = path.into_inner();
    let availability = body
        .get("availability")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::BadRequest("availability is required".to_string()))?;

    if ![Availability::Available.as_str(), Availability::Busy.as_str()].contains(&availability) {
        return Err(AppError::BadRequest(
            "availability must be 'available' or 'busy'".to_string(),
        ));
    }

    state
        .db
        .get_volunteer(&volunteer_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("volunteer {} not found", volunteer_id)))?;

    state
        .db
        .update_volunteer_availability(&volunteer_id, availability)
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "volunteer_id": volunteer_id,
        "availability": availability
    })))
}

/// GET /matches?limit=50&offset=0
#[get("/matches")]
pub async fn list_matches(
    state: web::Data<AppState>,
    query: web::Query<PaginationParams>,
) -> Result<HttpResponse, AppError> {
    let limit = query.limit.clamp(1, 200);
    let offset = query.offset.max(0);
    let (items, total) = state.db.list_matches_paged(limit, offset).await?;
    Ok(HttpResponse::Ok().json(serde_json::json!({
        "items": items,
        "total": total,
        "limit": limit,
        "offset": offset,
    })))
}

/// DELETE /v1/admin/matches/archive?cutoff_days=90
/// Archives completed/declined/failed matches older than cutoff_days.
/// Archived matches stay in DB (soft-delete) and are excluded from active queries.
#[delete("/admin/matches/archive")]
pub async fn archive_old_matches(
    state: web::Data<AppState>,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> Result<HttpResponse, AppError> {
    let cutoff_days: i32 = query
        .get("cutoff_days")
        .and_then(|s| s.parse().ok())
        .unwrap_or(90);

    if cutoff_days < 1 {
        return Err(AppError::BadRequest("cutoff_days must be >= 1".to_string()));
    }

    let archived = state.db.archive_old_matches(cutoff_days).await?;
    info!("[ARCHIVE] archived {} matches older than {} days", archived, cutoff_days);

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "archived": archived,
        "cutoff_days": cutoff_days,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{http::StatusCode, test, App};

    use crate::test_helpers::{make_state, test_volunteer, MockDb};

    #[actix_web::test]
    async fn register_volunteer_empty_name_returns_400() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(register_volunteer),
        )
        .await;

        let body = serde_json::json!({
            "name": "",
            "phone": "0812345678",
            "skills": ["driving"],
            "area": "BKK"
        });
        let req = test::TestRequest::post()
            .uri("/volunteers")
            .set_json(&body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn register_volunteer_empty_skills_returns_400() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(register_volunteer),
        )
        .await;

        let body = serde_json::json!({
            "name": "สมชาย",
            "phone": "0812345678",
            "skills": [],
            "area": "BKK"
        });
        let req = test::TestRequest::post()
            .uri("/volunteers")
            .set_json(&body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn register_volunteer_empty_area_returns_400() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(register_volunteer),
        )
        .await;

        let body = serde_json::json!({
            "name": "สมชาย",
            "phone": "0812345678",
            "skills": ["driving"],
            "area": ""
        });
        let req = test::TestRequest::post()
            .uri("/volunteers")
            .set_json(&body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn register_volunteer_valid_returns_201_with_id() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(register_volunteer),
        )
        .await;

        let body = serde_json::json!({
            "name": "สมชาย ใจดี",
            "phone": "0812345678",
            "email": "somchai@example.com",
            "skills": ["driving"],
            "area": "BKK"
        });
        let req = test::TestRequest::post()
            .uri("/volunteers")
            .set_json(&body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::CREATED);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert!(body["volunteer_id"].as_str().unwrap().starts_with("VOL-"));
        assert_eq!(body["availability"], "available");
    }

    #[actix_web::test]
    async fn update_location_lat_too_low_returns_400() {
        let db = MockDb::new().with_volunteer(test_volunteer("VOL-TEST0001"));
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(update_location),
        )
        .await;

        let req = test::TestRequest::patch()
            .uri("/volunteers/VOL-TEST0001/location")
            .set_json(&serde_json::json!({"lat": 4.0, "lng": 100.5}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn update_location_lng_out_of_range_returns_400() {
        let db = MockDb::new().with_volunteer(test_volunteer("VOL-TEST0001"));
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(update_location),
        )
        .await;

        let req = test::TestRequest::patch()
            .uri("/volunteers/VOL-TEST0001/location")
            .set_json(&serde_json::json!({"lat": 13.7, "lng": 110.0}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn update_location_volunteer_not_found_returns_404() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(update_location),
        )
        .await;

        let req = test::TestRequest::patch()
            .uri("/volunteers/VOL-NOTEXIST/location")
            .set_json(&serde_json::json!({"lat": 13.7, "lng": 100.5}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[actix_web::test]
    async fn update_location_valid_returns_200() {
        let db = MockDb::new().with_volunteer(test_volunteer("VOL-TEST0001"));
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(update_location),
        )
        .await;

        let req = test::TestRequest::patch()
            .uri("/volunteers/VOL-TEST0001/location")
            .set_json(&serde_json::json!({"lat": 13.7563, "lng": 100.5018}))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["volunteer_id"], "VOL-TEST0001");
        assert!((body["lat"].as_f64().unwrap() - 13.7563).abs() < 1e-9);
    }

    #[actix_web::test]
    async fn get_location_not_found_returns_404() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(get_location),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/volunteers/VOL-NOTEXIST/location")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[actix_web::test]
    async fn get_location_no_gps_data_returns_404() {
        let mut vol = test_volunteer("VOL-TEST0001");
        vol.last_lat = None;
        vol.last_lng = None;
        let db = MockDb::new().with_volunteer(vol);
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(get_location),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/volunteers/VOL-TEST0001/location")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[actix_web::test]
    async fn get_location_with_gps_returns_200() {
        let mut vol = test_volunteer("VOL-TEST0001");
        vol.last_lat = Some(13.7563);
        vol.last_lng = Some(100.5018);
        vol.location_updated_at = Some(Utc::now());

        let db = MockDb::new().with_volunteer(vol);
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(get_location),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/volunteers/VOL-TEST0001/location")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["volunteer_id"], "VOL-TEST0001");
    }
}
