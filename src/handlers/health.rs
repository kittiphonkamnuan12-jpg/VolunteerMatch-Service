use actix_web::{get, web, HttpResponse};
use serde_json::json;

use crate::AppState;

#[utoipa::path(
    get,
    path = "/health",
    responses(
        (status = 200, description = "Service is healthy"),
        (status = 503, description = "Service degraded — DB unreachable")
    ),
    tag = "Health"
)]
#[get("/health")]
pub async fn health_check(state: web::Data<AppState>) -> HttpResponse {
    match state.db.ping().await {
        Ok(_) => HttpResponse::Ok().json(json!({
            "status": "ok",
            "service": "VolunteerMatch Service",
            "version": "1.0.0"
        })),
        Err(e) => HttpResponse::ServiceUnavailable().json(json!({
            "status": "degraded",
            "service": "VolunteerMatch Service",
            "version": "1.0.0",
            "error": e.to_string()
        })),
    }
}
